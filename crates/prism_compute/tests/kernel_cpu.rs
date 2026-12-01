//! CPU-only tests of `#[derive(Kernel)]`: generated module text, bindings, layout, `shader_defs`
//! of the `#[variant]`s and Rust↔shader validation with reflection (no GPU).

use bevy::asset::{Assets, Handle};
use bevy::math::{UVec3, Vec4};
use bevy::prelude::Image;
use bevy::shader::Shader;
use prism_compute::{
    Access, Kernel, KernelBindingKind, KernelResource, generate_module_source, validate_kernel,
    workgroup_count,
};
use prism_gpu::{GpuBuffer, GpuEnum, GpuTexture, GpuType, gpu_type};
use prism_shader::{ShaderDefVal, reflect};

#[gpu_type(module = "kc::boids", auto_pad)]
#[derive(Clone, Copy, Debug)]
pub struct Boid {
    pub position: bevy::math::Vec3,
    pub velocity: bevy::math::Vec3,
}

/// No module: declared inline in the generated module.
#[gpu_type(auto_pad, uniform)]
#[derive(Clone, Copy, Debug)]
pub struct Params {
    pub dt: f32,
    pub count: u32,
}

#[derive(GpuType, Clone, Copy, Debug, PartialEq, Eq)]
#[gpu(module = "kc::modes")]
#[repr(u32)]
pub enum Quality {
    Low,
    High = 3,
}

#[derive(Kernel, Clone)]
#[kernel(
    shader = "shaders/boids.wesl",
    entry = "simulate",
    constants(WG = 128, SCALE = 0.5)
)]
pub struct SimulateBoids {
    #[storage(read_write)]
    boids: GpuBuffer<Boid>,
    #[storage(read_write, atomic)]
    count: GpuBuffer<u32>,
    #[uniform]
    params: Params,
    #[storage_texture(write, format = "rgba32float")]
    canvas: GpuTexture,
    #[texture(sampler)]
    flow: Handle<Image>,
    #[storage(read)]
    colors: GpuBuffer<Vec4>,
    #[variant]
    use_obstacles: bool,
    #[variant]
    quality: Quality,
    #[allow(dead_code)]
    not_a_binding: f32,
}

fn kernel() -> SimulateBoids {
    SimulateBoids {
        boids: GpuBuffer::from_handle(Handle::default()),
        count: GpuBuffer::from_handle(Handle::default()),
        params: Params::new(0.016, 7),
        canvas: GpuTexture(Handle::default()),
        flow: Handle::default(),
        colors: GpuBuffer::from_handle(Handle::default()),
        use_obstacles: true,
        quality: Quality::High,
        not_a_binding: 1.0,
    }
}

/// `#[param]` and `#[uniform]` are two spellings of the same binding (prism-3xc.15).
#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/alias.wesl", name = "alias_check")]
pub struct WithParam {
    #[storage(read)]
    input: GpuBuffer<f32>,
    #[param]
    params: Params,
    #[param]
    scale: f32,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/alias.wesl", name = "alias_check")]
pub struct WithUniform {
    #[storage(read)]
    input: GpuBuffer<f32>,
    #[uniform]
    params: Params,
    #[uniform]
    scale: f32,
}

#[test]
fn param_and_uniform_generate_the_same_binding_layout() {
    let (p, u) = (WithParam::bindings(), WithUniform::bindings());
    assert_eq!(p.len(), 3);
    assert_eq!(p.len(), u.len());
    for (a, b) in p.iter().zip(&u) {
        // Everything but the source location (a different struct, a different line).
        assert_eq!(
            (
                a.name,
                a.group,
                a.binding,
                format!("{:?}", a.kind),
                &a.wgsl_type
            ),
            (
                b.name,
                b.group,
                b.binding,
                format!("{:?}", b.kind),
                &b.wgsl_type
            ),
        );
        assert_eq!(
            (a.elem_size, a.size, a.rust_type),
            (b.elem_size, b.size, b.rust_type)
        );
    }
    assert!(matches!(p[1].kind, KernelBindingKind::Uniform));
    assert!(matches!(p[2].kind, KernelBindingKind::Uniform));
    assert_eq!(
        generate_module_source(WithParam::NAME, &p),
        generate_module_source(WithUniform::NAME, &u)
    );

    let with_param = WithParam {
        input: GpuBuffer::from_handle(Handle::default()),
        params: Params::new(0.5, 3),
        scale: 2.0,
    };
    let with_uniform = WithUniform {
        input: GpuBuffer::from_handle(Handle::default()),
        params: Params::new(0.5, 3),
        scale: 2.0,
    };
    assert_eq!(with_param.resources().len(), with_uniform.resources().len());
    assert_eq!(with_param.shader_defs(), with_uniform.shader_defs());
}

#[test]
fn names_and_metadata() {
    assert_eq!(SimulateBoids::NAME, "simulate_boids");
    assert_eq!(SimulateBoids::MODULE, "prism_generated::simulate_boids");
    assert_eq!(SimulateBoids::entry_point(), "simulate");
    let k = kernel();
    assert_eq!(
        k.constants(),
        vec![("WG".to_string(), 128.0), ("SCALE".to_string(), 0.5)]
    );
    assert_eq!(
        k.shader_defs(),
        vec![
            ShaderDefVal::Bool("USE_OBSTACLES".into(), true),
            ShaderDefVal::UInt("QUALITY".into(), 3),
            ShaderDefVal::Bool("QUALITY_LOW".into(), false),
            ShaderDefVal::Bool("QUALITY_HIGH".into(), true),
        ]
    );
    let mut k2 = kernel();
    k2.use_obstacles = false;
    assert_ne!(k.variant_key(), k2.variant_key());
    k2.use_obstacles = true;
    assert_eq!(k.variant_key(), k2.variant_key());
}

#[test]
fn bindings_and_resources() {
    let b = SimulateBoids::bindings();
    let names: Vec<_> = b.iter().map(|b| (b.name, b.binding)).collect();
    assert_eq!(
        names,
        [
            ("boids", 0),
            ("count", 1),
            ("params", 2),
            ("canvas", 3),
            ("flow", 4),
            ("flow_sampler", 5),
            ("colors", 6)
        ]
    );
    assert_eq!(
        b[0].kind,
        KernelBindingKind::Storage {
            access: Access::ReadWrite,
            atomic: false
        }
    );
    assert_eq!(b[0].elem_size, Some(32));
    assert_eq!(b[2].size, Some(<Params as prism_gpu::GpuLayout>::SIZE));
    let r = kernel().resources();
    assert_eq!(r.len(), b.len());
    assert!(matches!(&r[2], KernelResource::Uniform(bytes) if bytes.len() == 8));
    assert!(matches!(r[5], KernelResource::Sampler(_)));
    // The layout has one entry per binding.
    let layout = prism_compute::bind_group_layout("t", &b);
    assert_eq!(layout.entries.len(), 7);
}

#[test]
fn generated_module_text() {
    let (module, src) = SimulateBoids::generated_module();
    assert_eq!(module, "prism_generated::simulate_boids");
    let expected_tail = "\
@group(0) @binding(0) var<storage, read_write> boids: array<Boid>;
@group(0) @binding(1) var<storage, read_write> count: array<atomic<u32>>;
@group(0) @binding(2) var<uniform> params: Params;
@group(0) @binding(3) var canvas: texture_storage_2d<rgba32float, write>;
@group(0) @binding(4) var flow: texture_2d<f32>;
@group(0) @binding(5) var flow_sampler: sampler;
@group(0) @binding(6) var<storage, read> colors: array<vec4<f32>>;
";
    assert!(src.ends_with(expected_tail), "{src}");
    assert!(src.contains("import kc::boids::Boid;\n"), "{src}");
    // `Params` has no module: declared inline.
    assert!(src.contains("struct Params {"), "{src}");
    assert_eq!(
        src,
        generate_module_source("simulate_boids", &SimulateBoids::bindings())
    );
}

#[test]
fn gpu_enum_constants() {
    assert_eq!(Quality::High.to_gpu(), 3);
    assert_eq!(u32::from(Quality::Low), 0);
    assert_eq!(
        Quality::wgsl_definitions(),
        "const Quality_Low: u32 = 0u;\nconst Quality_High: u32 = 3u;\n"
    );
    assert_eq!(<Quality as GpuEnum>::MODULE, Some("kc::modes"));
}

#[test]
fn workgroup_math() {
    assert_eq!(
        workgroup_count(UVec3::new(100_000, 1, 1), [128, 1, 1]).x,
        782
    );
    assert_eq!(
        workgroup_count(UVec3::new(512, 512, 1), [8, 8, 1]),
        UVec3::new(64, 64, 1)
    );
}

// ---------------------------------------------------------------------------
// Validation with reflection (WESL composition on the CPU)
// ---------------------------------------------------------------------------

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/x.wesl", entry = "main", constants(WG = 32))]
struct Small {
    #[storage(read)]
    input: GpuBuffer<u32>,
    #[storage(write)]
    output: GpuBuffer<u32>,
}

fn reflect_small(user: &str) -> prism_shader::ShaderReflection {
    let mut shaders = Assets::<Shader>::default();
    let (module, src) = Small::generated_module();
    let _gen = shaders.add(Shader::from_wesl(
        src,
        prism_shader::module_asset_path(module),
    ));
    let h = shaders.add(Shader::from_wesl(user.to_string(), "kc/user.wesl"));
    reflect(&shaders, &h, &[]).expect("composes")
}

#[test]
fn validates_generated_bindings_and_resolves_override_workgroup() {
    let refl = reflect_small(
        "import prism_generated::small::{input, output};\n\
         override WG: u32 = 16;\n\
         @compute @workgroup_size(WG, 2) fn main(@builtin(global_invocation_id) id: vec3<u32>) {\n\
             output[id.x] = input[id.x];\n\
         }\n",
    );
    let v = validate_kernel(
        Small::NAME,
        Small::MODULE,
        "main",
        &Small::bindings(),
        &refl,
    )
    .expect("valid");
    assert_eq!(v.entry.workgroup_size_overrides[0].as_deref(), Some("WG"));
    assert_eq!(
        v.entry
            .resolve_workgroup_size(&[("WG".into(), 64.0)], &v.overrides)
            .unwrap(),
        [64, 2, 1]
    );
    // No pipeline value: uses the shader default.
    assert_eq!(
        v.entry.resolve_workgroup_size(&[], &v.overrides).unwrap(),
        [16, 2, 1]
    );
}

#[test]
fn mismatch_and_unknown_bindings_are_errors() {
    // Access: Rust says read, the shader writes.
    let refl = reflect_small(
        "@group(0) @binding(0) var<storage, read_write> input: array<u32>;\n\
         @group(0) @binding(1) var<storage, read_write> output: array<u32>;\n\
         @compute @workgroup_size(1) fn main() { input[0] = 1u; output[0] = 2u; }\n",
    );
    let e = validate_kernel(
        Small::NAME,
        Small::MODULE,
        "main",
        &Small::bindings(),
        &refl,
    )
    .unwrap_err();
    assert!(e.message.contains("access mismatch"), "{e}");

    // Unknown binding with a suggestion.
    let refl = reflect_small(
        "@group(0) @binding(0) var<storage, read> inpu: array<u32>;\n\
         @group(0) @binding(1) var<storage, read_write> output: array<u32>;\n\
         @compute @workgroup_size(1) fn main() { output[0] = inpu[0]; }\n",
    );
    let e = validate_kernel(
        Small::NAME,
        Small::MODULE,
        "main",
        &Small::bindings(),
        &refl,
    )
    .unwrap_err();
    assert!(e.message.contains("`inpu`"), "{e}");
    assert!(e.help.iter().any(|h| h.contains("`input`")), "{e}");

    // Wrong slot.
    let refl = reflect_small(
        "@group(0) @binding(1) var<storage, read> input: array<u32>;\n\
         @group(0) @binding(0) var<storage, read_write> output: array<u32>;\n\
         @compute @workgroup_size(1) fn main() { output[0] = input[0]; }\n",
    );
    let e = validate_kernel(
        Small::NAME,
        Small::MODULE,
        "main",
        &Small::bindings(),
        &refl,
    )
    .unwrap_err();
    assert!(e.message.contains("@binding(1)"), "{e}");

    // Entry point with a typo.
    let refl = reflect_small(
        "import prism_generated::small::output;\n\
         @compute @workgroup_size(1) fn mainn() { output[0] = 1u; }\n",
    );
    let e = validate_kernel(
        Small::NAME,
        Small::MODULE,
        "main",
        &Small::bindings(),
        &refl,
    )
    .unwrap_err();
    assert!(e.help.iter().any(|h| h.contains("`mainn`")), "{e}");
}

// ---------------------------------------------------------------------------
// Phase 2, wave 2: ping_pong and dynamic ComputeJob
// ---------------------------------------------------------------------------

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/pp.wesl")]
struct Pp {
    #[storage(ping_pong)]
    state: prism_compute::DoubleBuffer<f32>,
    #[storage_texture(ping_pong, format = "rgba8unorm")]
    img: prism_compute::DoubleTexture,
}

#[test]
fn ping_pong_generates_in_out_bindings() {
    let b = Pp::bindings();
    let names: Vec<_> = b.iter().map(|b| (b.name, b.binding)).collect();
    assert_eq!(
        names,
        [
            ("state_in", 0),
            ("state_out", 1),
            ("img_in", 2),
            ("img_out", 3)
        ]
    );
    let src = generate_module_source(Pp::NAME, &b);
    assert!(
        src.contains("var<storage, read> state_in: array<f32>;"),
        "{src}"
    );
    assert!(
        src.contains("var<storage, read_write> state_out: array<f32>;"),
        "{src}"
    );
    assert!(src.contains("var img_in: texture_2d<f32>;"), "{src}");
    assert!(
        src.contains("var img_out: texture_storage_2d<rgba8unorm, write>;"),
        "{src}"
    );
}

fn reflect_user(user: &str) -> prism_shader::ShaderReflection {
    let mut shaders = Assets::<Shader>::default();
    let h = shaders.add(Shader::from_wesl(user.to_string(), "kc/dyn.wesl"));
    reflect(&shaders, &h, &[]).expect("composes")
}

#[test]
fn compute_job_resolution_by_name() {
    use prism_compute::{ComputeJob, KernelAsset, resolve_compute_job};
    let refl = reflect_user(
        "struct P { k: f32, o: f32, pad: vec2<f32> }\n\
         @group(0) @binding(0) var<storage, read> src: array<f32>;\n\
         @group(0) @binding(1) var<storage, read_write> dst: array<f32>;\n\
         @group(0) @binding(2) var<uniform> p: P;\n\
         override WG: u32 = 8;\n\
         @compute @workgroup_size(WG) fn run(@builtin(global_invocation_id) i: vec3<u32>) {\n\
             dst[i.x] = src[i.x] * p.k + p.o;\n\
         }\n",
    );
    let h = Handle::<KernelAsset>::default();
    let buf = GpuBuffer::<f32>::from_handle(Handle::default());
    let ok = ComputeJob::new(h.clone())
        .bind("src", &buf)
        .bind("dst", &buf)
        .set("k", 2.0f32)
        .set("p.o", 1.0f32)
        .set("WG", 32u32);
    let r = resolve_compute_job("t", "run", &ok, &refl).expect("resolve");
    assert_eq!(r.workgroup_size, [32, 1, 1]);
    assert_eq!(r.constants, [("WG".to_string(), 32.0)]);
    let KernelResource::Uniform(bytes) = &r.resources[2] else {
        panic!("uniform")
    };
    assert_eq!(&bytes[..8], bytemuck::cast_slice::<f32, u8>(&[2.0, 1.0]));
    // Access: src read-only, dst read-write.
    assert_eq!(
        r.bindings[0].kind,
        KernelBindingKind::Storage {
            access: Access::Read,
            atomic: false
        }
    );
    assert_eq!(
        r.bindings[1].kind,
        KernelBindingKind::Storage {
            access: Access::ReadWrite,
            atomic: false
        }
    );

    let typo = ComputeJob::new(h.clone())
        .bind("src", &buf)
        .bind("dstt", &buf);
    let e = resolve_compute_job("t", "run", &typo, &refl).unwrap_err();
    assert!(
        e.help.iter().any(|h| h.contains("did you mean `dst`?")),
        "{e}"
    );
    let missing = ComputeJob::new(h.clone()).bind("src", &buf);
    let e = resolve_compute_job("t", "run", &missing, &refl).unwrap_err();
    assert!(
        e.message.contains("`dst`") && e.message.contains("is not bound"),
        "{e}"
    );
    let wrong_type = ComputeJob::new(h.clone())
        .bind("src", &buf)
        .bind("dst", &buf)
        .set("k", 2u32);
    let e = resolve_compute_job("t", "run", &wrong_type, &refl).unwrap_err();
    assert!(e.message.contains("`f32`"), "{e}");
    let bad_entry = ComputeJob::new(h).bind("src", &buf).bind("dst", &buf);
    let e = resolve_compute_job("t", "rn", &bad_entry, &refl).unwrap_err();
    assert!(e.help.iter().any(|h| h.contains("`run`")), "{e}");
}
