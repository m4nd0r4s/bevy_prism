//! `GpuType` tests (no GPU): layout, generated WESL, encase (bead GTENC) and module
//! registration.

use bevy::color::LinearRgba;
use bevy::math::*;
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType, encase};
use prism_gpu::prelude::*;
use prism_gpu::{GpuTypeModules, layout::StructLayout};

#[derive(GpuType, Clone, Copy, Debug, PartialEq)]
#[gpu(module = "test::g")]
#[repr(C)]
pub struct PosFlags {
    pub position: Vec3,
    pub flags: u32,
}

#[gpu_type(module = "game::boids", auto_pad)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Boid {
    pub position: Vec3,
    pub velocity: Vec3,
    pub flags: u32,
}

#[gpu_type(module = "test::g", auto_pad)]
#[derive(Clone, Copy, Debug)]
pub struct Flock {
    pub id: u32,
    pub leader: Boid,
    pub weight: f32,
    pub offset: Vec2,
}

#[gpu_type(module = "test::g", auto_pad)]
#[derive(Clone, Copy, Debug)]
pub struct Mixed {
    pub a: f32,
    pub b: Vec2,
    pub c: Vec3A,
    pub d: f32,
    pub e: Mat4,
    pub f: IVec3,
    pub g: i32,
}

#[gpu_type(module = "test::g", auto_pad)]
#[derive(Clone, Copy, Debug)]
pub struct Xform {
    pub basis: Mat3A,
    pub scale: f32,
    pub tint: LinearRgba,
    pub m2: Mat2,
}

#[gpu_type(module = "test::g", auto_pad, uniform)]
#[derive(Clone, Copy, Debug)]
pub struct Small {
    pub x: f32,
}

#[gpu_type(module = "test::g", auto_pad, uniform)]
#[derive(Clone, Copy, Debug)]
pub struct UniCfg {
    pub a: f32,
    pub inner: Small,
    pub b: f32,
    pub arr: [Vec4; 2],
}

/// No module, validation only.
#[derive(GpuType, Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Plain {
    pub a: Vec4,
    pub b: UVec2,
    pub c: IVec2,
}

#[test]
fn layouts_match_spike() {
    assert_eq!(<PosFlags as GpuLayout>::SIZE, 16);
    assert_eq!(
        Boid::GPU_LAYOUT,
        StructLayout {
            offsets: [0, 16, 28],
            pad_before: [0, 4, 0],
            tail_pad: 0,
            size: 32,
            align: 16
        }
    );
    assert_eq!(size_of::<Boid>(), 32);
    assert_eq!(<Flock as GpuLayout>::SIZE, 64);
    assert_eq!(<Mixed as GpuLayout>::SIZE, 128);
    assert_eq!(Mixed::GPU_LAYOUT.offsets, [0, 8, 16, 32, 48, 112, 124]);
    assert_eq!(<UniCfg as GpuLayout>::SIZE, 80);
    assert_eq!(UniCfg::GPU_LAYOUT.offsets, [0, 16, 32, 48]);
    assert_eq!(<Xform as GpuLayout>::SIZE, 96);
    assert_eq!(Xform::GPU_LAYOUT.offsets, [0, 48, 64, 80]);
    assert_eq!(<[Vec3A; 3] as GpuLayout>::SIZE, 48);
    assert_eq!(<[u32; 3] as GpuLayout>::wgsl_type(), "array<u32, 3>");
    assert_eq!(<Boid as GpuLayout>::UNIFORM_ALIGN, 16);
    assert_eq!(<Boid as GpuType>::MODULE, Some("game::boids"));
    assert_eq!(<Plain as GpuType>::MODULE, None);
    assert_eq!(<u32 as GpuType>::MODULE, None);
}

#[test]
fn generated_wesl() {
    let boid = Boid::wgsl_definitions();
    assert!(boid.contains("struct Boid {"), "{boid}");
    assert!(
        boid.contains("velocity: vec3<f32>,  // offset 16"),
        "{boid}"
    );
    let flock = Flock::wgsl_definitions();
    let bi = flock.find("struct Boid").expect("Boid included");
    let fi = flock.find("struct Flock").expect("Flock");
    assert!(bi < fi, "dependencies first:\n{flock}");
    assert_eq!(flock.matches("struct Boid").count(), 1);
    let mixed = Mixed::wgsl_definitions();
    assert!(
        mixed.contains("@size(16) c: vec3<f32>,  // offset 16"),
        "{mixed}"
    );
    let uni = UniCfg::wgsl_definitions();
    assert!(
        uni.contains("@align(16) @size(16) inner: Small,  // offset 16"),
        "{uni}"
    );
    assert!(<u32 as GpuType>::wgsl_definitions().is_empty());
}

// ---- Bead GTENC: encase via byte copy ----

#[derive(ShaderType)]
struct BoidEncase {
    position: Vec3,
    velocity: Vec3,
    flags: u32,
}

#[derive(ShaderType)]
struct SmallEncase {
    x: f32,
}

#[derive(ShaderType)]
struct UniCfgEncase {
    a: f32,
    #[shader(align(16))]
    #[shader(size(16))]
    inner: SmallEncase,
    b: f32,
    arr: [Vec4; 2],
}

/// An encase struct that contains a `GpuType` as a field.
#[derive(ShaderType)]
struct Outer {
    a: f32,
    boid: Boid,
}

#[test]
fn encase_bytes_identical() {
    let bd = Boid::new(vec3(1.0, 2.0, 3.0), vec3(4.0, 5.0, 6.0), 7);
    let mut a = encase::StorageBuffer::new(Vec::<u8>::new());
    a.write(&BoidEncase {
        position: bd.position,
        velocity: bd.velocity,
        flags: bd.flags,
    })
    .unwrap();
    let mut b = encase::StorageBuffer::new(Vec::<u8>::new());
    b.write(&bd).unwrap();
    assert_eq!(a.into_inner(), b.into_inner());
    assert_eq!(<Boid as ShaderType>::min_size().get(), 32);

    let uc = UniCfg::new(
        1.25,
        Small::new(2.5),
        3.75,
        [vec4(1.0, 2.0, 3.0, 4.0), vec4(5.0, 6.0, 7.0, 8.0)],
    );
    let mut a = encase::UniformBuffer::new(Vec::<u8>::new());
    a.write(&UniCfgEncase {
        a: uc.a,
        inner: SmallEncase { x: uc.inner.x },
        b: uc.b,
        arr: uc.arr,
    })
    .unwrap();
    let mut b = encase::UniformBuffer::new(Vec::<u8>::new());
    b.write(&uc).unwrap();
    let (a, b) = (a.into_inner(), b.into_inner());
    assert_eq!(a, b);
    assert_eq!(b, bytemuck::bytes_of(&uc));

    // Reading back (ReadFrom/CreateFrom).
    let back: UniCfg = encase::UniformBuffer::new(b.as_slice()).create().unwrap();
    assert_eq!(bytemuck::bytes_of(&back), bytemuck::bytes_of(&uc));
    let mut into = UniCfg::new(0.0, Small::new(0.0), 0.0, [Vec4::ZERO; 2]);
    encase::UniformBuffer::new(b.as_slice())
        .read(&mut into)
        .unwrap();
    assert_eq!(bytemuck::bytes_of(&into), bytemuck::bytes_of(&uc));

    // Nested in an encase struct: the Boid sits at offset 16 (AlignOf 16).
    let mut o = encase::StorageBuffer::new(Vec::<u8>::new());
    o.write(&Outer { a: 9.0, boid: bd }).unwrap();
    let o = o.into_inner();
    assert_eq!(o.len(), 48);
    assert_eq!(&o[16..48], bytemuck::bytes_of(&bd));
}

#[test]
fn storage_struct_that_is_uniform_compatible() {
    // Boid wasn't marked `uniform`, but the layout is the same in both address spaces.
    <Boid as ShaderType>::assert_uniform_compat();
    let mut u = encase::UniformBuffer::new(Vec::<u8>::new());
    u.write(&Boid::new(Vec3::ONE, Vec3::ONE, 1)).unwrap();
}

#[test]
#[should_panic(expected = "is not valid in the uniform address space")]
fn storage_struct_not_uniform_compatible_panics() {
    #[gpu_type(auto_pad)]
    #[derive(Clone, Copy)]
    struct Weights {
        w: [f32; 4],
    }
    <Weights as ShaderType>::assert_uniform_compat();
}

/// A `GpuType` in an `AsBindGroup`'s `#[uniform]` (only needs to compile).
#[derive(AsBindGroup, Clone)]
#[allow(dead_code)]
struct MyMaterialData {
    #[uniform(0)]
    cfg: UniCfg,
    #[uniform(1)]
    boid: Boid,
}

// ---- Module registration ----

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Shader>()
        .insert_resource(prism_shader::PrismShaderSettings { mirror_dir: None })
        .add_plugins(PrismGpuPlugin);
    app
}

#[test]
fn register_gpu_type_publishes_modules() {
    let mut app = app();
    app.register_gpu_type::<Flock>()
        .register_gpu_type::<Mixed>()
        .register_gpu_type::<Boid>();
    let modules = app.world().resource::<prism_shader::GeneratedModules>();
    let boids = modules.source("game::boids").expect("game::boids");
    assert!(boids.contains("struct Boid {"));
    let g = modules.source("test::g").expect("test::g");
    assert!(g.contains("import game::boids::Boid;"), "{g}");
    assert!(
        g.contains("struct Flock {") && g.contains("struct Mixed {"),
        "{g}"
    );
    assert!(!g.contains("struct Boid {"), "{g}");
    assert_eq!(
        app.world()
            .resource::<GpuTypeModules>()
            .source("test::g")
            .as_deref(),
        Some(g)
    );
    // Plain has no module: nothing is published.
    app.register_gpu_type::<Plain>();
}
